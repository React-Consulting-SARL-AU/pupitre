use gpui::{
    AnyElement, App, Global, InteractiveElement, IntoElement, ParentElement, Styled, deferred, div,
};
use serde_json::{Value, json};
use ui::scale::u;
use ui::{ActiveTheme, Dragged, IconName, MenuItem, Place, Reorderable, dragging};

use crate::i18n::t;
use crate::memory::{recall, remember};
use crate::order::{moved, neighbour, put_at_usual_place};
use crate::stores::navigation::View;
use crate::views::shell::sidebar::{ROW_GAP, glyph, view_entry};
use crate::views::shell::sidebar_entry::SidebarEntry;
use crate::views::shell::sidebar_folder::chevron;
use crate::views::shell::sidebar_menu::{RowMenu, step_items};
use crate::views::shell::view_title;

/// A page of the server, in the order and the section it has until the reader moves it.
struct Page {
    view: View,
    icon: IconName,
    folded: bool,
}

const fn page(view: View, icon: IconName, folded: bool) -> Page {
    Page { view, icon, folded }
}

/// The less-used pages are folded so the projects stay high.
const PAGES: &[Page] = &[
    page(View::Dashboard, IconName::LayoutDashboard, false),
    page(View::Services, IconName::Boxes, false),
    page(View::Files, IconName::Files, false),
    page(View::Activity, IconName::Activity, true),
    page(View::Backups, IconName::DatabaseBackup, true),
    page(View::Access, IconName::KeyRound, true),
    page(View::Ports, IconName::EthernetPort, true),
];

const PAGES_KEY: &str = "sidebarPages";
const MORE_KEY: &str = "sidebarMore";
const LIST: &str = "pages";
const PUT_IN: &str = "put-in-more";
const TAKE_OUT: &str = "take-out-of-more";
const RESTORE: &str = "restore";

/// Where "More" shows, and where it can be dropped on when nothing is in it.
pub const MORE: &str = "sidebar-more";
pub const MORE_SLOT: &str = "sidebar-more-slot";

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

/// The server's pages as this computer's reader arranged them, the same for every server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Pages {
    shown: Vec<View>,
    more: Vec<View>,
}

fn views(folded: bool) -> Vec<View> {
    PAGES
        .iter()
        .filter(|page| page.folded == folded)
        .map(|page| page.view)
        .collect()
}

fn read(list: Option<&Value>) -> Vec<View> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|slug| View::parse(slug.as_str()?))
        .filter(|view| PAGES.iter().any(|page| page.view == *view))
        .collect()
}

impl Pages {
    fn by_default() -> Self {
        Self {
            shown: views(false),
            more: views(true),
        }
    }

    /// A page the memory does not know, brought by an update, comes at its default place.
    fn from(remembered: Option<&Value>) -> Self {
        let Some(remembered) = remembered.filter(|value| value.is_object()) else {
            return Self::by_default();
        };
        let mut pages = Self::default();

        for (list, folded) in [("shown", false), ("more", true)] {
            for view in read(remembered.get(list)) {
                if !pages.holds(view) {
                    pages.list(folded).push(view);
                }
            }
        }

        let usual: Vec<View> = PAGES.iter().map(|page| page.view).collect();

        for page in PAGES {
            if !pages.holds(page.view) {
                put_at_usual_place(pages.list(page.folded), &page.view, &usual);
            }
        }

        pages
    }

    fn held(cx: &App) -> Self {
        Self::from(recall(cx, PAGES_KEY).as_ref())
    }

    fn holds(&self, view: View) -> bool {
        self.shown.contains(&view) || self.more.contains(&view)
    }

    fn list(&mut self, folded: bool) -> &mut Vec<View> {
        if folded {
            &mut self.more
        } else {
            &mut self.shown
        }
    }

    fn beside(mut self, view: View, beside: View, after: bool) -> Self {
        if view == beside {
            return self;
        }

        for folded in [false, true] {
            let list = self.list(folded);

            if list.contains(&beside) {
                *list = moved(list, &view, &beside, after);
            } else {
                list.retain(|held| *held != view);
            }
        }

        self
    }

    /// At the foot of the section, "More" or the pages above it.
    fn at_foot(mut self, view: View, folded: bool) -> Self {
        self.shown.retain(|held| *held != view);
        self.more.retain(|held| *held != view);
        self.list(folded).push(view);
        self
    }

    fn neighbour(&self, view: View, by: isize) -> Option<View> {
        [&self.shown, &self.more]
            .into_iter()
            .find_map(|list| neighbour(list, &view, by))
            .copied()
    }

    fn keep(self, cx: &mut App) {
        let slugs = |list: &[View]| list.iter().map(|view| view.slug()).collect::<Vec<_>>();
        let written = if self == Self::by_default() {
            Value::Null
        } else {
            json!({ "shown": slugs(&self.shown), "more": slugs(&self.more) })
        };

        remember(cx, [(PAGES_KEY, written)]);
        cx.refresh_windows();
    }
}

fn step(view: View, by: isize, cx: &mut App) {
    let pages = Pages::held(cx);

    if let Some(beside) = pages.neighbour(view, by) {
        pages.beside(view, beside, by > 0).keep(cx);
    }
}

fn restore_item(pages: &Pages, cx: &App) -> MenuItem {
    MenuItem::new(RESTORE, t(cx).shell.sidebar_restore_pages)
        .icon(IconName::RotateCcw)
        .disabled(*pages == Pages::by_default())
}

fn page_row(page: &Page, folded: bool, pages: &Pages, here: View, cx: &App) -> AnyElement {
    let words = &t(cx).shell;
    let view = page.view;
    let slug = view.slug();
    let (gesture, word) = if folded {
        (TAKE_OUT, words.sidebar_take_out_of_more)
    } else {
        (PUT_IN, words.sidebar_put_in_more)
    };
    let [up, down] = step_items(
        pages.neighbour(view, -1).is_some(),
        pages.neighbour(view, 1).is_some(),
        cx,
    );
    let menu = RowMenu::new(
        format!("page-menu-{slug}"),
        view_entry(view, page.icon, here, cx),
    )
    .item(up)
    .item(down)
    .item(
        MenuItem::new(gesture, word)
            .icon(IconName::Ellipsis)
            .parted(true),
    )
    .item(restore_item(pages, cx).parted(true))
    .on_step(move |by, cx| step(view, by, cx))
    .on_pick(move |gesture, _, cx| match gesture {
        RESTORE => Pages::by_default().keep(cx),
        _ => Pages::held(cx).at_foot(view, gesture == PUT_IN).keep(cx),
    });

    Reorderable::new(
        format!("page-row-{slug}"),
        Dragged::new(LIST, slug, view_title(view, t(cx))).icon(page.icon),
        div()
            .debug_selector(move || format!("page-{slug}"))
            .child(menu),
    )
    .on_step(move |by, _, cx| step(view, by, cx))
    .on_drop(move |dragged, place, _, cx| {
        if let Some(dropped) = View::parse(&dragged.key) {
            Pages::held(cx)
                .beside(dropped, view, place.is_after())
                .keep(cx);
        }
    })
    .into_any_element()
}

/// A page dropped on "More" goes to its foot; on its top edge, to the foot of the pages above.
fn more_target(id: &'static str, row: impl IntoElement, cx: &App) -> Reorderable {
    Reorderable::new(id, Dragged::new(LIST, "", t(cx).shell.sidebar_more), row)
        .fixed(true)
        .holds()
        .on_drop(|dragged, place, _, cx| {
            if let Some(dropped) = View::parse(&dragged.key) {
                Pages::held(cx)
                    .at_foot(dropped, place == Place::Inside)
                    .keep(cx);
            }
        })
}

fn more_entry(open: bool, pages: &Pages, cx: &App) -> AnyElement {
    let entry = SidebarEntry::new(MORE, t(cx).shell.sidebar_more, false)
        .bullet(glyph(IconName::Ellipsis, cx))
        .suffix(div().pr_1().child(chevron(open, cx)))
        .on_pick(|_, cx| toggle_more(cx));
    let menu = RowMenu::new("page-menu-more", entry)
        .item(restore_item(pages, cx))
        .on_pick(|_, _, cx| Pages::by_default().keep(cx));

    more_target(
        "page-row-more",
        div().debug_selector(|| MORE.into()).child(menu),
        cx,
    )
    .into_any_element()
}

/// Laid over what follows the last page for the time of a drag: an empty "More" can be filled and nothing moves.
fn with_more_slot(last: AnyElement, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    let slot = div()
        .debug_selector(|| MORE_SLOT.into())
        .rounded(u(ui::tokens::RADIUS_SM))
        .border_1()
        .border_dashed()
        .border_color(colors.line_strong)
        .bg(colors.surface)
        .child(
            SidebarEntry::new(MORE, t(cx).shell.sidebar_more, false)
                .bullet(glyph(IconName::Ellipsis, cx)),
        );

    div()
        .relative()
        .child(last)
        .child(deferred(
            div()
                .absolute()
                .top_full()
                .left_0()
                .right_0()
                .pt(u(ROW_GAP))
                .pb_2()
                .bg(colors.surface)
                .child(more_target("page-row-more", slot, cx)),
        ))
        .into_any_element()
}

/// The pages shown, then "More" and what it holds; the page on screen keeps it open.
pub fn page_entries(here: View, cx: &App) -> Vec<AnyElement> {
    let pages = Pages::held(cx);
    let row = |view: &View, folded: bool| {
        PAGES
            .iter()
            .find(|page| page.view == *view)
            .map(|page| page_row(page, folded, &pages, here, cx))
    };
    let mut entries: Vec<AnyElement> = pages
        .shown
        .iter()
        .filter_map(|view| row(view, false))
        .collect();

    if pages.more.is_empty() {
        let dragged = dragging(cx).is_some_and(|dragged| dragged.list == LIST);

        if let Some(last) = entries.pop_if(|_| dragged) {
            entries.push(with_more_slot(last, cx));
        }

        return entries;
    }

    let open = more_open(cx) || pages.more.contains(&here);

    entries.push(more_entry(open, &pages, cx));

    if open {
        entries.extend(pages.more.iter().filter_map(|view| row(view, true)));
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(shown: &[&str], more: &[&str]) -> Pages {
        Pages::from(Some(&json!({ "shown": shown, "more": more })))
    }

    fn slugs(pages: &Pages) -> [Vec<&'static str>; 2] {
        [&pages.shown, &pages.more].map(|list| list.iter().map(|view| view.slug()).collect())
    }

    #[test]
    fn a_page_the_memory_does_not_know_comes_at_its_default_place() {
        assert_eq!(Pages::from(None), Pages::by_default());
        assert_eq!(Pages::from(Some(&json!("odd"))), Pages::by_default());
        assert_eq!(
            slugs(&pages(
                &[
                    "files",
                    "access",
                    "nowhere",
                    "project",
                    "dashboard",
                    "files"
                ],
                &["dashboard"]
            )),
            [
                vec!["files", "access", "dashboard", "services"],
                vec!["activity", "backups", "ports"]
            ]
        );
    }

    #[test]
    fn a_page_crosses_into_more_and_back_and_more_can_be_emptied() {
        let emptied = views(true)
            .into_iter()
            .fold(Pages::by_default(), |pages, view| {
                pages.at_foot(view, false)
            });

        assert_eq!(
            slugs(&emptied),
            [
                vec![
                    "dashboard",
                    "services",
                    "files",
                    "activity",
                    "backups",
                    "access",
                    "ports"
                ],
                vec![]
            ]
        );

        let filled = emptied.at_foot(View::Files, true);

        assert_eq!(filled.more, [View::Files]);

        let beside = filled.beside(View::Dashboard, View::Files, false);

        assert_eq!(beside.more, [View::Dashboard, View::Files]);
        assert_eq!(beside.shown[0], View::Services);
        assert_eq!(
            beside.clone().beside(View::Files, View::Files, true),
            beside
        );
    }

    #[test]
    fn a_step_stays_in_its_section() {
        let pages = Pages::by_default();

        assert_eq!(pages.neighbour(View::Files, 1), None);
        assert_eq!(pages.neighbour(View::Activity, -1), None);
        assert_eq!(pages.neighbour(View::Services, -1), Some(View::Dashboard));
    }
}
