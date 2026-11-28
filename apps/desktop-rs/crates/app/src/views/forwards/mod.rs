mod ports;
mod row;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div,
};
use ui::scale::u;
use ui::{ActiveTheme, ButtonVariant, CountPill, IconButton, IconName, Label, ScrollArea};

use crate::i18n::{locale, t};
use crate::stores::servers::Servers;
use crate::views::forwards::row::forward_row;
use crate::views::forwards::store::Forwards;

const LIST_HEIGHT: f32 = 240.;

/// The sidebar's local port rows (Electron's `ForwardsPanel`); it draws nothing while no forward is open.
pub fn sidebar_panel(cx: &mut App) -> Option<AnyElement> {
    if let Some(panel) = cx.try_global::<Panel>() {
        return Some(panel.0.clone().into_any_element());
    }

    let forwards = Forwards::get(cx);
    let panel = cx.new(|cx| ForwardsPanel::new(forwards, cx));

    cx.set_global(Panel(panel.clone()));

    Some(panel.into_any_element())
}

struct Panel(Entity<ForwardsPanel>);

impl Global for Panel {}

/// Followed from the always-drawn sidebar, so a forward outlives the page that opened it.
pub struct ForwardsPanel {
    forwards: Entity<Forwards>,
}

impl ForwardsPanel {
    pub fn new(forwards: Entity<Forwards>, cx: &mut Context<Self>) -> Self {
        cx.observe(&forwards, |_, _, cx| cx.notify()).detach();
        cx.observe(&Servers::get(cx), |_, _, cx| cx.notify())
            .detach();

        Self { forwards }
    }
}

impl Render for ForwardsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let held = self.forwards.read(cx);
        let open = held.list();

        if open.is_empty() {
            return div().into_any_element();
        }

        let words = &t(cx).forwards;
        let colors = cx.theme().colors;
        let folded = held.folded();
        let servers = Servers::get(cx).read(cx);
        let spans = open
            .iter()
            .map(|forward| forward.server_id.as_str())
            .collect::<BTreeSet<_>>()
            .len()
            > 1;

        let toggle = {
            let forwards = self.forwards.clone();

            IconButton::new(
                "forwards-toggle",
                if folded {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                },
                words.panel_toggle,
            )
            .variant(ButtonVariant::Discreet)
            .glyph(12.)
            .on_click(move |_, _, cx| {
                forwards.update(cx, |forwards, cx| forwards.toggle_fold(cx));
            })
        };

        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .pt_2()
            .pb_1()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(Label::new(words.panel))
                    .child(CountPill::new(
                        locale(cx).plural(words.panel_count, open.len()),
                    )),
            )
            .child(toggle);

        let rows = open.iter().enumerate().map(|(index, forward)| {
            let name = spans
                .then(|| {
                    servers
                        .list()
                        .iter()
                        .find(|server| server.id == forward.server_id)
                        .map(|server| server.name.as_str())
                })
                .flatten();
            let row = div().child(forward_row(forward, name, &self.forwards, cx));

            if index == 0 {
                row
            } else {
                row.border_t_1().border_color(colors.line)
            }
        });

        let list = (!folded).then(|| {
            div().flex().flex_col().max_h(u(LIST_HEIGHT)).child(
                ScrollArea::new("forwards-list")
                    .flex()
                    .flex_col()
                    .children(rows),
            )
        });

        div()
            .mx_2()
            .mt_2()
            .flex()
            .flex_col()
            .rounded_md()
            .border_1()
            .border_color(colors.line)
            .bg(colors.base)
            .debug_selector(|| "forwards-panel".to_owned())
            .child(header)
            .children(list)
            .into_any_element()
    }
}
