use std::collections::{HashMap, HashSet};

use contract::schema::CompletionsResult;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, Keystroke, MouseButton, ParentElement,
    Styled, div, prelude::FluentBuilder, px,
};
use ui::scale::u;
use ui::{ActiveTheme, TypeExt};

use crate::completion::{
    CompletionState, KeyAction, Sources, Words, insertion, key_action, path_base, propose, split,
    under_root,
};
use crate::view::{TerminalEvent, TerminalView};

const LIST_HEIGHT: f32 = 260.;
const LIST_WIDTH: f32 = 260.;
const LIST_GAP: f32 = 4.;

/// What a shell tab completes from, and what it shows: a list under the cursor and the rest of a past line.
#[derive(Default)]
pub(super) struct Completer {
    words: Words,
    hints: [String; 3],
    sources: Sources,
    paths: HashMap<String, Vec<String>>,
    asked: HashSet<String>,
    state: CompletionState,
    /// Set by a key that edits or moves back, so what was erased is not drawn again as a suggestion.
    quiet: bool,
    closed_for: Option<String>,
}

impl TerminalView {
    /// Only a shell gets completion: Claude, Codex and the process consoles handle their own input.
    pub fn enable_completion(&mut self, words: Words, hints: [String; 3]) {
        self.completer = Some(Completer {
            words,
            hints,
            ..Completer::default()
        });
    }

    pub fn completion(&self) -> Option<&CompletionState> {
        self.completer.as_ref().map(|completer| &completer.state)
    }

    /// The agent's grammar and the server's projects, read once per server by the app.
    pub fn set_completion_sources(
        &mut self,
        catalog: Option<CompletionsResult>,
        projects: Vec<String>,
        processes: HashMap<String, Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(completer) = self.completer.as_mut() {
            completer.sources.catalog = catalog;
            completer.sources.projects = projects;
            completer.sources.processes = processes;
            self.recompute_completion(cx);
        }
    }

    /// Memory only: a typed line can carry a token, so history never touches disk.
    pub fn set_history(&mut self, history: Vec<String>, cx: &mut Context<Self>) {
        if let Some(completer) = self.completer.as_mut() {
            completer.sources.history = history;
            self.recompute_completion(cx);
        }
    }

    /// The agent's answer for a folder under the projects root.
    pub fn set_paths(&mut self, asked: &str, paths: Vec<String>, cx: &mut Context<Self>) {
        if let Some(completer) = self.completer.as_mut() {
            completer.asked.remove(asked);
            completer.paths.insert(asked.to_owned(), paths);
            self.recompute_completion(cx);
        }
    }

    pub(super) fn recompute_completion(&mut self, cx: &mut Context<Self>) {
        let line = self.screen.prompt_line();
        let dir = self.screen.dir().unwrap_or_default().to_owned();
        let at_end = self.screen.at_end_of_line();
        let Some(completer) = self.completer.as_mut() else {
            return;
        };
        let Some(line) = line.filter(|_| !completer.quiet) else {
            completer.state = CompletionState::default();
            cx.notify();

            return;
        };
        let where_ = split(&line);
        let base = path_base(&where_);
        let asked = base.as_ref().and_then(|base| {
            let root = &completer.sources.catalog.as_ref()?.root;

            under_root(root, &dir, base)
        });
        let mut sources = completer.sources.clone();

        if let (Some(asked), Some(base)) = (&asked, &base) {
            match completer.paths.get(asked) {
                Some(listed) => {
                    sources.paths = listed
                        .iter()
                        .map(|entry| format!("{base}{entry}"))
                        .collect();
                }
                None if completer.asked.insert(asked.clone()) => {
                    cx.emit(TerminalEvent::Paths(asked.clone()));
                }
                None => {}
            }
        }

        let (candidates, ghost) = propose(&line, &sources, &completer.words);
        let same_line = line == completer.state.line;
        let selection = completer
            .state
            .selection
            .filter(|_| same_line)
            .map(|at| at.min(candidates.len().saturating_sub(1)))
            .filter(|_| !candidates.is_empty());

        completer.state = CompletionState {
            closed: completer.closed_for.as_deref() == Some(line.as_str()),
            token: where_.token,
            line,
            candidates,
            selection,
            ghost: if at_end { ghost } else { String::new() },
        };
        cx.notify();
    }

    /// The program's own line changed: a mark, an echo, a recalled history entry.
    pub(super) fn completion_after_output(&mut self, cx: &mut Context<Self>) {
        for command in self.screen.take_commands() {
            cx.emit(TerminalEvent::Command(command));
        }

        if let Some(completer) = self.completer.as_mut()
            && self.screen.prompt_line().is_none()
        {
            completer.closed_for = None;
            completer.quiet = false;
        }

        self.recompute_completion(cx);
    }

    /// True when the key was the completion's to take; otherwise it goes on to the shell.
    pub(super) fn completion_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(completer) = self.completer.as_mut() else {
            return false;
        };

        match key_action(&completer.state, keystroke) {
            KeyAction::Quiet => {
                completer.quiet = true;
                completer.state = CompletionState::default();
                cx.notify();

                false
            }
            KeyAction::Type => {
                completer.quiet = false;

                false
            }
            KeyAction::Accept(index) => {
                self.accept_candidate(index, cx);

                true
            }
            KeyAction::Ghost => {
                let ghost = completer.state.ghost.clone();

                self.send(ghost.into_bytes(), cx);

                true
            }
            KeyAction::Choose(selection) => {
                completer.state.selection = selection;
                cx.notify();

                true
            }
            KeyAction::Dismiss { pass } => {
                completer.closed_for = Some(completer.state.line.clone());
                completer.state.closed = true;
                cx.notify();

                !pass
            }
            KeyAction::Pass => false,
        }
    }

    pub fn accept_candidate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(completer) = self.completer.as_ref() else {
            return;
        };
        let Some(candidate) = completer.state.candidates.get(index) else {
            return;
        };
        let typed = insertion(candidate, &completer.state.line, &completer.state.token);

        if !typed.is_empty() {
            self.send(typed.into_bytes(), cx);
        }
    }

    /// The ghost after the cursor and the list under it, flipped above near the bottom.
    pub(super) fn completion_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let completer = self.completer.as_ref()?;
        let state = &completer.state;
        let layout = self.layout.get()?;
        let (column, line) = self.screen.cursor();

        if state.closed || (state.candidates.is_empty() && state.ghost.is_empty()) {
            return None;
        }

        let colors = cx.theme().colors;
        let line_height = self.line_height();
        let left = f32::from(layout.cell) * column as f32;
        let top = line_height * line as f32 + self.scrolling.fraction();
        let height = f32::from(layout.bounds.size.height);
        let width = f32::from(layout.bounds.size.width);
        let zoom = self.zoom;
        let flip_up = top + line_height + LIST_HEIGHT * zoom > height;
        let ghost = (!state.ghost.is_empty()).then(|| {
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .h(px(line_height))
                .font_data()
                .text_size(px(self.drawn().font_size))
                .line_height(px(line_height))
                .text_color(colors.ink_4)
                .whitespace_nowrap()
                .child(state.ghost.clone())
        });
        let view = cx.entity();
        let rows = state
            .candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let active = state.selection == Some(index);
                let chooser = view.clone();

                div()
                    .id(("completion", index))
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .px_3()
                    .py_1()
                    .text_color(if active { colors.ink } else { colors.ink_2 })
                    .when(active, |row| row.bg(colors.sunken))
                    .hover(|row| row.bg(colors.sunken))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        chooser.update(cx, |view, cx| view.accept_candidate(index, cx));
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_3()
                            .flex_none()
                            .font_data()
                            .text_caption()
                            .text_color(if active { colors.ink } else { colors.ink_3 })
                            .child(candidate.kind.mark()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .font_data()
                            .text_small()
                            .child(candidate.text.clone()),
                    )
                    .children(candidate.help.clone().map(|help| {
                        div()
                            .flex_none()
                            .text_caption()
                            .text_color(colors.ink_3)
                            .child(help)
                    }))
            });
        let list = (!state.candidates.is_empty()).then(|| {
            let place = div()
                .absolute()
                .left(px(left.min(width - LIST_WIDTH * zoom).max(0.)))
                .min_w(u(256.))
                .max_w(u(576.))
                .overflow_hidden()
                .rounded_md()
                .border_1()
                .border_color(colors.line)
                .bg(colors.raised)
                .shadow(cx.theme().overlay.clone());
            let place = if flip_up {
                place.bottom(px(height - top + LIST_GAP * zoom))
            } else {
                place.top(px(top + line_height + LIST_GAP * zoom))
            };

            place.child(div().py_1().children(rows)).child(
                div()
                    .flex()
                    .gap_3()
                    .border_t_1()
                    .border_color(colors.line)
                    .px_3()
                    .py_1()
                    .font_data()
                    .text_caption()
                    .text_color(colors.ink_3)
                    .children(completer.hints.iter().cloned()),
            )
        });

        Some(
            div()
                .absolute()
                .inset_0()
                .children(ghost)
                .children(list)
                .into_any_element(),
        )
    }
}
