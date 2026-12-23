use std::sync::Arc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, SharedString, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_base::input::{
    EditorState, InputEditorStyle, InputEvent, InputState, RangeDecoration,
    RangeDecorationCollection, RangeDecorationStyle,
};
use ui::scale::u;
use ui::tokens::RADIUS_MD;
use ui::{
    ActiveTheme, Button, ButtonSize, ButtonVariant, IconButton, IconName, TextField, Theme, TypeExt,
};

use crate::i18n::{fill, locale, t};
use crate::views::files::search::{Found, MATCH_CAP, Query, step};
use crate::views::files::store::Files;
use crate::views::files::syntax::{self, Lang, Tones};

fn editor_style(theme: &Theme) -> InputEditorStyle {
    let colors = theme.colors;

    InputEditorStyle {
        foreground: colors.ink,
        muted_foreground: colors.ink_3,
        background: colors.sunken,
        border: colors.line,
        selection: colors.line_strong,
        caret: colors.ink,
        editor_active_line: Some(colors.surface),
        editor_gutter_background: Some(colors.sunken),
        highlight_styles: Arc::new(Tones::new(theme)),
        ..InputEditorStyle::default()
    }
}

/// Below this a search field cannot show a word, so its buttons wrap to the next line instead.
const FIELD_MIN: f32 = 180.;

#[derive(Clone, Copy)]
enum Switch {
    Case,
    Word,
    Regexp,
}

/// Electron's search panel: the query and its switches, the matches marked in the text, the one selected.
pub(super) struct Search {
    pub(super) find: Entity<InputState>,
    replace: Entity<InputState>,
    query: Query,
    found: Found,
    current: Option<usize>,
    marks: RangeDecorationCollection,
    _changed: [Subscription; 2],
}

/// Electron's CodeMirror editor on gpui-base's editing engine: line numbers, history, wrapping, colours, find and replace.
pub struct FileEditor {
    pub path: String,
    /// The file's text the buffer is known to hold; none once the reader types.
    given: Option<SharedString>,
    files: Entity<Files>,
    state: Entity<EditorState>,
    pub(super) search: Option<Search>,
    _changed: [Subscription; 2],
}

impl FileEditor {
    pub fn new(
        path: String,
        text: &str,
        files: Entity<Files>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = Lang::of_path(&path).map_or("", Lang::name);
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .searchable(false)
                .soft_wrap(true)
                .language(language)
        });

        state.update(cx, |state, cx| {
            state.set_highlighter_factory(syntax::factory(), cx);
            state.set_value(text.to_owned(), window, cx);
        });

        let changed = [
            cx.subscribe(&state, |this, state, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.given = None;
                    let text = state.read(cx).value().to_string();

                    this.files.update(cx, |files, cx| files.edit(text, cx));
                    this.look(cx);
                }
            }),
            cx.observe_global::<Theme>(|this, cx| this.mark(cx)),
        ];

        Self {
            path,
            given: None,
            files,
            state,
            search: None,
            _changed: changed,
        }
    }

    /// Only a fresh read replaces the buffer; after a save the buffer already is the file.
    pub fn take(&mut self, text: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.given.as_ref() == Some(text) {
            return;
        }

        let current = self.state.read(cx).value();

        if current.as_ref() != text.as_ref() {
            self.state
                .update(cx, |state, cx| state.set_value(text.clone(), window, cx));
            self.look(cx);
        }

        self.given = Some(text.clone());
    }

    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            search.find.focus_handle(cx).focus(window, cx);
            return;
        }

        let words = &t(cx).files;
        let selected = self.state.read(cx).selected_value().to_string();
        let seed = if selected.contains('\n') {
            String::new()
        } else {
            selected
        };
        let find = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(words.search_label)
                .default_value(seed.clone())
        });
        let replace = cx.new(|cx| InputState::new(window, cx).placeholder(words.search_replace));
        let marks = self.state.update(cx, |state, cx| {
            state.create_range_decorations_collection(Vec::new(), cx)
        });
        let changed = [
            cx.subscribe(&find, |this, find, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let text = find.read(cx).value().to_string();

                    this.set(|query| query.text = text, cx);
                }
                InputEvent::PressEnter { shift, .. } => this.step(!*shift, cx),
                _ => {}
            }),
            cx.subscribe_in(
                &replace,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.replace_one(window, cx);
                    }
                },
            ),
        ];

        find.focus_handle(cx).focus(window, cx);
        self.search = Some(Search {
            find,
            replace,
            query: Query {
                text: seed,
                ..Query::default()
            },
            found: Found::Nothing,
            current: None,
            marks,
            _changed: changed,
        });
        self.look(cx);
    }

    pub(super) fn set(&mut self, change: impl FnOnce(&mut Query), cx: &mut Context<Self>) {
        if let Some(search) = self.search.as_mut() {
            change(&mut search.query);
        }

        self.look(cx);
    }

    fn toggle(&mut self, switch: Switch, cx: &mut Context<Self>) {
        self.set(
            |query| match switch {
                Switch::Case => query.case = !query.case,
                Switch::Word => query.word = !query.word,
                Switch::Regexp => query.regexp = !query.regexp,
            },
            cx,
        );
    }

    /// Finds again over the text as it stands: the selection is the current match when it is one.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_mut() else {
            return;
        };

        let state = self.state.read(cx);
        let text = state.value();
        let selected = state.selected_range();

        search.found = search.query.find(&text);
        search.current = search
            .found
            .ranges()
            .iter()
            .position(|range| *range == selected);
        self.mark(cx);
    }

    fn mark(&mut self, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else {
            return;
        };

        let colors = cx.theme().colors;
        let decorations = search
            .found
            .ranges()
            .iter()
            .enumerate()
            .flat_map(|(at, range)| {
                let (fill, frame) = if search.current == Some(at) {
                    (colors.line_strong, colors.ink)
                } else {
                    (colors.raised, colors.line_strong)
                };

                [
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(fill),
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Frame)
                        .with_color(frame),
                ]
            })
            .collect();

        search.marks.set(decorations, cx);
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_mut() else {
            return;
        };

        let selected = self.state.read(cx).selected_range();
        let Some(at) = step(search.found.ranges(), &selected, forward) else {
            return;
        };
        let range = search.found.ranges()[at].clone();

        search.current = Some(at);
        self.state
            .update(cx, |state, cx| state.set_selected_range(range, cx));
        self.mark(cx);
    }

    /// As CodeMirror's `replaceNext`: a selected match is replaced and the next one selected; otherwise the next one is selected first.
    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let Some(range) = search
            .current
            .and_then(|at| search.found.ranges().get(at).cloned())
        else {
            self.step(true, cx);
            return;
        };

        let text = self.state.read(cx).value();
        let with = search.replace.read(cx).value().to_string();
        let replacement = search.query.replacement(&text, &range, &with);

        self.state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement, window, cx);
        });
        self.look(cx);
        self.step(true, cx);
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else {
            return;
        };

        let text = self.state.read(cx).value();
        let with = search.replace.read(cx).value().to_string();

        if let Some(replaced) = search.query.replace_all(&text, &with) {
            self.state
                .update(cx, |state, cx| state.replace_all(replaced, window, cx));
            self.look(cx);
        }
    }

    fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = self.search.as_ref() else {
            return;
        };
        let Some((first, rest)) = search.found.ranges().split_first() else {
            return;
        };

        let (first, rest) = (first.clone(), rest.to_vec());

        self.state.update(cx, |state, cx| {
            state.set_selected_range(first, cx);

            for range in rest {
                state.add_selection(range, cx);
            }

            state.focus(window, cx);
        });
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = self.search.take() {
            search.marks.dispose(cx);
        }

        self.state.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let command = keystroke.modifiers.platform || keystroke.modifiers.control;

        match (command, keystroke.key.as_str()) {
            (true, "s") => {
                self.files.update(cx, |files, cx| files.save(cx));
                cx.stop_propagation();
            }
            (true, "f") => {
                self.open_search(window, cx);
                cx.stop_propagation();
            }
            (false, "escape") if self.search.is_some() => {
                self.close_search(window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    /// What the count says, and whether it says the query is wrong.
    fn count(&self, cx: &App) -> Option<(SharedString, bool)> {
        let search = self.search.as_ref()?;
        let words = &t(cx).files;
        let total = search.found.ranges().len();

        let text = match (&search.found, search.current) {
            (Found::Nothing, _) => return None,
            (Found::Invalid, _) => return Some((words.search_invalid.into(), true)),
            _ if total == 0 => words.search_none.to_owned(),
            _ if search.found.capped() => {
                fill(words.search_capped, &[("count", &MATCH_CAP.to_string())])
            }
            (_, Some(at)) => fill(
                words.search_position,
                &[
                    ("current", &(at + 1).to_string()),
                    ("total", &total.to_string()),
                ],
            ),
            (_, None) => locale(cx).plural(words.search_count, total),
        };

        Some((text.into(), false))
    }

    fn search_panel(&self, search: &Search, cx: &mut Context<Self>) -> impl IntoElement {
        let words = &t(cx).files;
        let colors = cx.theme().colors;
        let found = !search.found.ranges().is_empty();
        let count = self.count(cx);

        let control = |id: &'static str, icon: IconName, label: &str| {
            IconButton::new(id, icon, label.to_owned()).glyph(12.)
        };
        let switch = |id: &'static str, icon: IconName, label: &str, on: bool, which: Switch| {
            control(id, icon, label)
                .toggled(on)
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(which, cx)))
        };
        let glyph = |icon: IconName| {
            gpui::svg()
                .path(icon.path())
                .size(u(12.))
                .text_color(colors.ink_4)
        };

        let row = || div().flex().flex_wrap().items_center().gap(u(6.));
        let field = || {
            div()
                .flex()
                .flex_1()
                .min_w(u(FIELD_MIN))
                .items_center()
                .gap(u(6.))
        };
        let group = || div().flex().flex_none().items_center().gap(u(6.));

        let find = field()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(TextField::line(&search.find).prefix(glyph(IconName::Search))),
            )
            .children(count.map(|(count, wrong)| {
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .font_data()
                    .text_caption()
                    .text_color(if wrong { colors.danger } else { colors.ink_3 })
                    .debug_selector(|| "files-search-count".to_owned())
                    .child(count)
            }));

        let controls = group()
            .child(switch(
                "search-case",
                IconName::CaseSensitive,
                words.search_case,
                search.query.case,
                Switch::Case,
            ))
            .child(switch(
                "search-word",
                IconName::WholeWord,
                words.search_word,
                search.query.word,
                Switch::Word,
            ))
            .child(switch(
                "search-regexp",
                IconName::Regex,
                words.search_regexp,
                search.query.regexp,
                Switch::Regexp,
            ))
            .child(div().mx(u(2.)).h_4().w(px(1.)).bg(colors.line))
            .child(
                control(
                    "search-previous",
                    IconName::ChevronUp,
                    words.search_previous,
                )
                .disabled(!found)
                .on_click(cx.listener(|this, _, _, cx| this.step(false, cx))),
            )
            .child(
                control("search-next", IconName::ChevronDown, words.search_next)
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, _, cx| this.step(true, cx))),
            )
            .child(
                control(
                    "search-select-all",
                    IconName::SquareDashedText,
                    words.search_select_all,
                )
                .disabled(!found)
                .on_click(cx.listener(|this, _, window, cx| this.select_all(window, cx))),
            )
            .child(
                control("search-close", IconName::X, words.search_close)
                    .variant(ButtonVariant::Discreet)
                    .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx))),
            );

        let replace = field().child(
            div()
                .flex_1()
                .min_w_0()
                .child(TextField::line(&search.replace).prefix(glyph(IconName::Replace))),
        );

        let replacing = group()
            .child(
                Button::new("search-replace-one", words.search_replace_one)
                    .icon(IconName::Replace)
                    .size(ButtonSize::Sm)
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, window, cx| this.replace_one(window, cx))),
            )
            .child(
                Button::new("search-replace-all", words.search_replace_all)
                    .icon(IconName::ReplaceAll)
                    .size(ButtonSize::Sm)
                    .disabled(!found)
                    .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
            );

        div()
            .flex()
            .flex_col()
            .gap(u(6.))
            .px_2()
            .py(u(6.))
            .bg(colors.surface)
            .border_b_1()
            .border_color(colors.line)
            .debug_selector(|| "files-search".to_owned())
            .child(row().child(find).child(controls))
            .child(row().child(replace).child(replacing))
    }
}

impl Focusable for FileEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Render for FileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let style = editor_style(&theme);

        self.state
            .update(cx, |state, _| state.set_editor_style(style));

        let panel = self
            .search
            .as_ref()
            .map(|search| self.search_panel(search, cx).into_any_element());

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .rounded(u(RADIUS_MD))
            .border_1()
            .border_color(colors.line)
            .bg(colors.sunken)
            .font_data()
            .text_data()
            .debug_selector(|| format!("file-editor-{}", self.path))
            .on_key_down(cx.listener(Self::on_key))
            .when_some(panel, |frame, panel| frame.child(panel))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(gpui_base::input::Editor::new(&self.state)),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::i18n::Locale;
    use crate::testing;
    use crate::views::files::fake::Agent;

    const ENV: &str = "PORT=3000\nHOST=localhost\nWORKERS=4\nexport_port=1\n";

    fn editor(cx: &mut TestAppContext) -> (Entity<FileEditor>, &mut VisualTestContext) {
        cx.update(|cx| testing::app(Locale::En, cx));

        let files = cx.update(|cx| cx.new(|cx| Files::new(Agent::new().shared(), cx)));
        let (editor, window) = cx.add_window_view(|window, cx| {
            FileEditor::new("app/.env".to_owned(), ENV, files, window, cx)
        });

        editor.update_in(window, |editor, window, cx| editor.open_search(window, cx));
        testing::settle(&window.executor());
        (editor, window)
    }

    fn typed(editor: &Entity<FileEditor>, query: &str, cx: &mut VisualTestContext) {
        editor.update_in(cx, |editor, window, cx| {
            let find = editor.search.as_ref().map(|search| search.find.clone());

            if let Some(find) = find {
                find.update(cx, |find, cx| find.set_value(query.to_owned(), window, cx));
            }

            editor.set(|search| search.text = query.to_owned(), cx);
        });
    }

    fn counted(editor: &Entity<FileEditor>, cx: &mut VisualTestContext) -> (usize, String) {
        editor.read_with(cx, |editor, cx| {
            let total = editor
                .search
                .as_ref()
                .map_or(0, |search| search.found.ranges().len());
            let said = editor.count(cx).map(|(said, _)| said.to_string());

            (total, said.unwrap_or_default())
        })
    }

    #[gpui::test]
    fn the_switches_narrow_the_search(cx: &mut TestAppContext) {
        let (editor, cx) = editor(cx);

        typed(&editor, "port", cx);
        assert_eq!(counted(&editor, cx), (3, "3 matches".to_owned()));

        editor.update(cx, |editor, cx| editor.toggle(Switch::Case, cx));
        assert_eq!(counted(&editor, cx).0, 2);

        editor.update(cx, |editor, cx| editor.toggle(Switch::Case, cx));
        editor.update(cx, |editor, cx| editor.toggle(Switch::Word, cx));
        assert_eq!(counted(&editor, cx).0, 1);

        editor.update(cx, |editor, cx| editor.toggle(Switch::Word, cx));
        editor.update(cx, |editor, cx| editor.toggle(Switch::Regexp, cx));
        typed(&editor, "^[A-Z]+=", cx);
        assert_eq!(counted(&editor, cx).0, 3);

        typed(&editor, "(", cx);
        assert_eq!(counted(&editor, cx), (0, "Invalid expression".to_owned()));
    }

    #[gpui::test]
    fn stepping_selects_and_every_match_can_be_selected(cx: &mut TestAppContext) {
        let (editor, cx) = editor(cx);

        typed(&editor, "=", cx);
        editor.update(cx, |editor, cx| editor.step(true, cx));
        assert_eq!(counted(&editor, cx).1, "1 of 4");

        editor.update(cx, |editor, cx| editor.step(false, cx));
        assert_eq!(counted(&editor, cx).1, "4 of 4");

        editor.update_in(cx, |editor, window, cx| editor.select_all(window, cx));

        let selected = editor.read_with(cx, |editor, cx| {
            editor.state.read(cx).selected_value().to_string()
        });

        assert!(selected.starts_with('='), "{selected:?}");
    }

    #[gpui::test]
    fn replacing_follows_the_query_and_its_groups(cx: &mut TestAppContext) {
        let (editor, cx) = editor(cx);
        let text = |editor: &Entity<FileEditor>, cx: &mut VisualTestContext| {
            editor.read_with(cx, |editor, cx| editor.state.read(cx).value().to_string())
        };

        editor.update(cx, |editor, cx| editor.toggle(Switch::Regexp, cx));
        typed(&editor, r"^(\w+)=(\d+)$", cx);
        editor.update_in(cx, |editor, window, cx| {
            if let Some(search) = editor.search.as_ref() {
                search
                    .replace
                    .update(cx, |replace, cx| replace.set_value("$1: $2", window, cx));
            }

            editor.replace_one(window, cx);
            editor.replace_one(window, cx);
        });

        assert!(text(&editor, cx).starts_with("PORT: 3000\n"));

        editor.update_in(cx, |editor, window, cx| editor.replace_all(window, cx));

        assert_eq!(
            text(&editor, cx),
            "PORT: 3000\nHOST=localhost\nWORKERS: 4\nexport_port: 1\n"
        );
    }
}
