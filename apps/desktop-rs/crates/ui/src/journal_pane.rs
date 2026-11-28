use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Axis, ElementId, FollowMode, HighlightStyle, InteractiveElement, InteractiveText,
    IntoElement, ListAlignment, ListState, MouseButton, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, StyledText, UnderlineStyle, Window, canvas, div, list, px,
    relative, svg,
};

use crate::focus::child_id;
use crate::glide::wheel_glide;
use crate::icon::IconName;
use crate::scale::{on, u};
use crate::scroll::scrollbar;
use crate::theme::ActiveTheme;
use crate::typography::TypeExt;

type Open = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type Follow = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// A run of a journal line: plain words, or an address that opens outside the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalPiece {
    Text(SharedString),
    Address(SharedString),
}

/// Where a process started, came back or stopped, drawn as a rule across the journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalMarkKind {
    Up,
    Restart,
    Down,
}

impl JournalMarkKind {
    fn icon(self) -> IconName {
        match self {
            Self::Up => IconName::Play,
            Self::Restart => IconName::RotateCcw,
            Self::Down => IconName::Square,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalContent {
    Line(Vec<JournalPiece>),
    /// `text` is the rule's words, the time already in them.
    Mark(JournalMarkKind, SharedString),
}

/// One row of a journal; `id`s rise by one per row, so rows dropped from the front are told from rows added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalRow {
    pub id: u64,
    pub content: JournalContent,
}

/// What the pane laid out last frame, so the next one only measures what changed.
struct Laid {
    state: ListState,
    first: Cell<Option<u64>>,
    count: Cell<usize>,
    following: Cell<bool>,
}

/// A process's journal: lines in the data face that wrap, addresses that open, rules where it started or stopped.
/// It follows the tail while `follow` holds, lets go when the reader scrolls up or presses a line,
/// and takes up again at the bottom.
#[derive(IntoElement)]
pub struct JournalPane {
    id: ElementId,
    label: SharedString,
    rows: Rc<Vec<JournalRow>>,
    follow: bool,
    on_follow_change: Option<Follow>,
    on_open: Option<Open>,
}

impl JournalPane {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        rows: Rc<Vec<JournalRow>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            rows,
            follow: true,
            on_follow_change: None,
            on_open: None,
        }
    }

    pub fn follow(mut self, follow: bool) -> Self {
        self.follow = follow;
        self
    }

    pub fn on_follow_change(
        mut self,
        handler: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_follow_change = Some(Rc::new(handler));
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }
}

/// A line's pieces as one text, with where its addresses sit in it.
fn joined(pieces: &[JournalPiece]) -> (SharedString, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut addresses = Vec::new();

    for piece in pieces {
        match piece {
            JournalPiece::Text(words) => text.push_str(words),
            JournalPiece::Address(address) => {
                addresses.push(text.len()..text.len() + address.len());
                text.push_str(address);
            }
        }
    }

    (text.into(), addresses)
}

/// Brings the list's rows in step with the journal: rows dropped from the front, then rows added at the end.
fn catch_up(laid: &Laid, rows: &[JournalRow]) {
    let first = rows.first().map(|row| row.id);
    let (was_first, was_count) = (laid.first.get(), laid.count.get());

    match (was_first, first) {
        (Some(was), Some(now)) if now >= was && ((now - was) as usize) <= was_count => {
            let dropped = (now - was) as usize;
            let kept = was_count - dropped;

            if dropped > 0 {
                laid.state.splice(0..dropped, 0);
            }
            if rows.len() > kept {
                laid.state.splice(kept..kept, rows.len() - kept);
            } else if rows.len() < kept {
                laid.state.splice(rows.len()..kept, 0);
            }
        }
        _ => laid.state.reset(rows.len()),
    }

    laid.first.set(first);
    laid.count.set(rows.len());
}

impl RenderOnce for JournalPane {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let overdraw = on(400., window);
        let laid = window
            .use_keyed_state(child_id(&self.id, "laid"), cx, |_, _| {
                let state = ListState::new(0, ListAlignment::Top, overdraw);

                state.set_follow_mode(FollowMode::Tail);
                Rc::new(Laid {
                    state,
                    first: Cell::new(None),
                    count: Cell::new(0),
                    following: Cell::new(true),
                })
            })
            .read(cx)
            .clone();

        catch_up(&laid, &self.rows);

        if self.follow && !laid.following.get() {
            laid.state.set_follow_mode(FollowMode::Tail);
            laid.state.scroll_to_end();
            laid.following.set(true);
        }

        let glide = wheel_glide(&self.id, laid.state.clone(), Axis::Vertical, window, cx);
        let watched = laid.clone();
        let change = self.on_follow_change.clone();
        // Read after the list's layout, which is where the list lets go of its tail or takes it back.
        let follow_watch = canvas(
            move |_, window, cx| {
                let now = watched.state.is_following_tail();

                if watched.following.replace(now) != now
                    && let Some(change) = change.clone()
                {
                    window.defer(cx, move |window, cx| change(now, window, cx));
                }
            },
            |_, _, _, _| {},
        );

        let rows = self.rows.clone();
        let open = self.on_open.clone();
        let link_id = child_id(&self.id, "address");
        let lines = list(laid.state.clone(), move |index, _, cx| {
            let colors = cx.theme().colors;

            match &rows[index].content {
                JournalContent::Mark(kind, text) => div()
                    .w_full()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_color(colors.ink)
                    .child(div().h(px(1.)).flex_1().bg(colors.line_strong))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(u(6.))
                            .whitespace_nowrap()
                            .text_caption()
                            .child(
                                svg()
                                    .path(kind.icon().path())
                                    .size(u(11.))
                                    .text_color(colors.ink),
                            )
                            .child(text.clone()),
                    )
                    .child(div().h(px(1.)).flex_1().bg(colors.line_strong))
                    .into_any_element(),
                JournalContent::Line(pieces) => {
                    let (text, addresses) = joined(pieces);
                    let underline = HighlightStyle {
                        underline: Some(UnderlineStyle {
                            thickness: px(1.),
                            color: Some(colors.ink_4),
                            wavy: false,
                        }),
                        ..HighlightStyle::default()
                    };
                    let styled = StyledText::new(text.clone())
                        .with_highlights(addresses.iter().map(|range| (range.clone(), underline)));
                    let open = open.clone();
                    let targets: Vec<SharedString> = addresses
                        .iter()
                        .map(|range| SharedString::from(text[range.clone()].to_owned()))
                        .collect();

                    div()
                        .min_h(u(1.))
                        .child(
                            InteractiveText::new(
                                ElementId::NamedInteger(link_id.to_string().into(), rows[index].id),
                                styled,
                            )
                            .on_click(
                                addresses,
                                move |at, window, cx| {
                                    if let (Some(open), Some(target)) = (&open, targets.get(at)) {
                                        open(target, window, cx);
                                    }
                                },
                            ),
                        )
                        .into_any_element()
                }
            }
        })
        .size_full();

        let pause = laid.clone();

        div()
            .id(self.id.clone())
            .aria_label(self.label)
            .debug_selector(|| JOURNAL.into())
            .relative()
            .size_full()
            .bg(colors.sunken)
            .px_4()
            .py_3()
            .font_data()
            .text_small()
            .line_height(relative(1.7))
            .text_color(colors.ink_2)
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                pause.state.pause_following_tail();
            })
            .child(lines)
            .child(glide)
            .child(follow_watch)
            .child(scrollbar(child_id(&self.id, "bar"), &laid.state))
    }
}

pub(crate) const JOURNAL: &str = "journal";

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64) -> JournalRow {
        JournalRow {
            id,
            content: JournalContent::Line(vec![JournalPiece::Text(format!("line {id}").into())]),
        }
    }

    fn laid() -> Laid {
        Laid {
            state: ListState::new(0, ListAlignment::Top, px(100.)),
            first: Cell::new(None),
            count: Cell::new(0),
            following: Cell::new(true),
        }
    }

    #[test]
    fn rows_dropped_from_the_front_and_added_at_the_end_are_told_apart() {
        let laid = laid();
        let first: Vec<_> = (10..20).map(row).collect();
        let later: Vec<_> = (13..25).map(row).collect();

        catch_up(&laid, &first);
        assert_eq!(laid.state.item_count(), 10);

        catch_up(&laid, &later);
        assert_eq!(laid.state.item_count(), 12);
        assert_eq!(laid.first.get(), Some(13));
    }

    #[test]
    fn a_line_keeps_its_addresses_where_they_sit() {
        let (text, addresses) = joined(&[
            JournalPiece::Text("ready on ".into()),
            JournalPiece::Address("http://127.0.0.1:3000".into()),
            JournalPiece::Text(" in 2s".into()),
        ]);

        assert_eq!(&text[addresses[0].clone()], "http://127.0.0.1:3000");
        assert!(text.ends_with(" in 2s"));
    }

    #[test]
    fn a_journal_started_over_is_laid_again() {
        let laid = laid();

        catch_up(&laid, &(50..60).map(row).collect::<Vec<_>>());
        catch_up(&laid, &(0..3).map(row).collect::<Vec<_>>());

        assert_eq!(laid.state.item_count(), 3);
    }
}
